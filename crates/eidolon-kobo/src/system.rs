//! Kobo Sage sysfs controls for ComfortLight PRO frontlight, battery, Wi-Fi,
//! and deep suspend (`mem`) with clean frontlight save/restore.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::Result;
use eidolon_hal::{SystemControl, SystemStatus};

pub struct KoboSystem {
    status: SystemStatus,
    white_led: Option<PathBuf>,
    warmth_mixer: Option<PathBuf>,
    warmth_is_0_to_10: bool,
}

impl KoboSystem {
    pub fn new() -> Self {
        let white_led = find_first_existing(&[
            "/sys/class/backlight/mxc_msp430.0/brightness",
            "/sys/class/backlight/tlc5947_bl/brightness",
            "/sys/class/leds/GLED/brightness",
            "/sys/class/backlight/backlight/brightness",
        ]);
        // Kobo Sage (cadmus) ComfortLight PRO warmth mixer (0..=10 scale)
        let sage_mixer = PathBuf::from("/sys/class/leds/aw99703-bl_FL1/color");
        let (warmth_mixer, warmth_is_0_to_10) = if sage_mixer.exists() {
            (Some(sage_mixer), true)
        } else {
            (
                find_first_existing(&[
                    "/sys/class/leds/RLED/brightness",
                    "/sys/class/leds/tlc5947_warm/brightness",
                ]),
                false,
            )
        };

        let mut sys = Self {
            status: SystemStatus::default(),
            white_led,
            warmth_mixer,
            warmth_is_0_to_10,
        };
        sys.refresh_telemetry();
        sys
    }

    fn refresh_telemetry(&mut self) {
        if let Some(cap) = read_u8_sysfs(&[
            "/sys/class/power_supply/battery/capacity",
            "/sys/class/power_supply/mc13892_bat/capacity",
            "/sys/class/power_supply/axp20x-battery/capacity",
        ]) {
            self.status.battery_percent = cap.min(100);
        }

        if let Some(st) = read_string_sysfs(&[
            "/sys/class/power_supply/battery/status",
            "/sys/class/power_supply/mc13892_bat/status",
        ]) {
            self.status.charging = st.eq_ignore_ascii_case("charging");
        }
        self.status.usb_connected = read_usb_connected();

        if let Some(b) = self
            .white_led
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.status.frontlight_brightness = b.min(100);
        }

        if let Some(w_raw) = self
            .warmth_mixer
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.status.frontlight_warmth = if self.warmth_is_0_to_10 {
                (w_raw.min(10)) * 10
            } else {
                w_raw.min(100)
            };
        }

        if let Some(oper) = read_string_sysfs(&["/sys/class/net/wlan0/operstate"]) {
            self.status.wifi_enabled = oper.eq_ignore_ascii_case("up");
        }
    }

    fn write_frontlight_raw(&self, brightness: u8, warmth: u8) {
        if let Some(ref path) = self.white_led {
            let _ = fs::write(path, format!("{}\n", brightness.min(100)));
        }
        if let Some(ref path) = self.warmth_mixer {
            let val = if self.warmth_is_0_to_10 {
                ((u16::from(warmth.min(100)) + 5) / 10).min(10) as u8
            } else {
                warmth.min(100)
            };
            let _ = fs::write(path, format!("{val}\n"));
        }
    }
}

impl Default for KoboSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemControl for KoboSystem {
    fn status(&self) -> SystemStatus {
        let mut copy = self.status;
        if let Some(cap) = read_u8_sysfs(&[
            "/sys/class/power_supply/battery/capacity",
            "/sys/class/power_supply/mc13892_bat/capacity",
        ]) {
            copy.battery_percent = cap.min(100);
        }
        if let Some(st) = read_string_sysfs(&["/sys/class/power_supply/battery/status"]) {
            copy.charging = st.eq_ignore_ascii_case("charging");
        }
        copy.usb_connected = read_usb_connected();
        copy
    }

    fn set_frontlight(&mut self, brightness: u8, warmth: u8) -> Result<()> {
        let b = brightness.min(100);
        let w = warmth.min(100);
        self.status.frontlight_brightness = b;
        self.status.frontlight_warmth = w;
        self.write_frontlight_raw(b, w);
        Ok(())
    }

    fn set_wifi(&mut self, enabled: bool) -> Result<()> {
        self.status.wifi_enabled = enabled;
        let script_name = if enabled { "wifi-up.sh" } else { "wifi-down.sh" };
        let candidates = [
            format!("/tmp/eidolon-run/{script_name}"),
            format!("/mnt/onboard/.adds/eidolon/{script_name}"),
        ];
        if let Some(script) = candidates.iter().find(|p| Path::new(p).exists()) {
            let _ = Command::new("/bin/sh").arg(script).status();
        } else {
            let state = if enabled { "up" } else { "down" };
            let _ = Command::new("/sbin/ifconfig").args(["wlan0", state]).status();
        }
        Ok(())
    }

    fn local_ip(&self) -> Option<String> {
        let iface = std::env::var("INTERFACE").unwrap_or_else(|_| "wlan0".to_string());
        if let Ok(out) = Command::new("/sbin/ifconfig").arg(&iface).output() {
            let txt = String::from_utf8_lossy(&out.stdout);
            for token in txt.split_whitespace() {
                if let Some(ip) = token.strip_prefix("addr:") {
                    if !ip.starts_with("127.") && ip.contains('.') {
                        return Some(ip.to_string());
                    }
                }
            }
        }
        if let Ok(out) = Command::new("ip").args(["-4", "addr", "show", &iface]).output() {
            let txt = String::from_utf8_lossy(&out.stdout);
            for line in txt.lines() {
                let trimmed = line.trim();
                if let Some(rest) = trimmed.strip_prefix("inet ") {
                    if let Some(ip) = rest.split('/').next() {
                        if !ip.starts_with("127.") && ip.contains('.') {
                            return Some(ip.to_string());
                        }
                    }
                }
            }
        }
        None
    }

    fn request_sleep(&mut self) -> Result<bool> {
        use std::time::{Duration, SystemTime};

        // 1. Tell Kobo's NTX/Sunxi kernel to prepare subsystems (touch/EPDC) for deep suspend.
        let has_extended = Path::new("/sys/power/state-extended").exists();
        if has_extended {
            if let Err(err) = fs::write("/sys/power/state-extended", "1") {
                eprintln!("[eidolon] suspend: state-extended=1 failed: {err}");
                return Ok(false);
            }
        }

        // 2. Sync storage and let power-button release / touch IRQs & EPDC settle (~1.2s).
        let _ = Command::new("sync").status();
        std::thread::sleep(Duration::from_millis(1200));

        // 3. Enter suspend-to-RAM. Use SystemTime (RTC-backed) because CLOCK_MONOTONIC
        //    pauses during Linux `mem` suspend.
        let t_wall = SystemTime::now();
        let write_res = fs::write("/sys/power/state", "mem");

        // 4. Always clear state-extended on resume or error.
        if has_extended {
            let _ = fs::write("/sys/power/state-extended", "0");
        }

        let elapsed = t_wall.elapsed().unwrap_or(Duration::ZERO);
        match write_res {
            Ok(()) => {
                eprintln!(
                    "[eidolon] suspend resumed cleanly after {:.1}s",
                    elapsed.as_secs_f64()
                );
                self.refresh_telemetry();
                // Only treat as a real user wake if we actually stayed suspended >= 1s;
                // otherwise stay safely on the Sleep lock screen until Power is pressed.
                Ok(elapsed >= Duration::from_secs(1))
            }
            Err(err) => {
                eprintln!(
                    "[eidolon] suspend aborted by kernel ({err}); staying on lock screen"
                );
                Ok(false)
            }
        }
    }
}

fn find_first_existing(paths: &[&str]) -> Option<PathBuf> {
    paths.iter().map(Path::new).find(|p| p.exists()).map(Path::to_path_buf)
}

fn read_string_sysfs(paths: &[&str]) -> Option<String> {
    for p in paths {
        if let Ok(s) = fs::read_to_string(p) {
            return Some(s.trim().to_string());
        }
    }
    None
}

fn read_u8_sysfs(paths: &[&str]) -> Option<u8> {
    read_string_sysfs(paths)?.parse::<u8>().ok()
}

/// Detect USB cable attachment on Kobo Sage (BD71828 PMIC + Sunxi fallback).
fn read_usb_connected() -> bool {
    // Kobo Sage (BD71828 PMIC) exports `/sys/class/power_supply/usb/online` (1 = plugged, 0 = unplugged).
    if let Some(online) = read_string_sysfs(&[
        "/sys/class/power_supply/usb/online",
        "/sys/class/power_supply/charger/online",
        "/sys/class/power_supply/ac/online",
    ]) {
        return online != "0";
    }
    // Fallback for Sunxi/NXP kernels without a dedicated `usb` power_supply node.
    if let Some(st) = read_string_sysfs(&[
        "/sys/class/power_supply/battery/status",
        "/sys/class/power_supply/mc13892_bat/status",
    ]) {
        return !st.eq_ignore_ascii_case("discharging");
    }
    false
}
