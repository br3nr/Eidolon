//! Kobo Sage sysfs controls for ComfortLight PRO frontlight, battery, Wi-Fi, and sleep.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::Result;
use eidolon_hal::{SystemControl, SystemStatus};

pub struct KoboSystem {
    status: SystemStatus,
    white_led: Option<PathBuf>,
    amber_led: Option<PathBuf>,
}

impl KoboSystem {
    pub fn new() -> Self {
        let white_led = find_first_existing(&[
            "/sys/class/backlight/mxc_msp430.0/brightness",
            "/sys/class/backlight/tlc5947_bl/brightness",
            "/sys/class/leds/GLED/brightness",
            "/sys/class/backlight/backlight/brightness",
        ]);
        let amber_led = find_first_existing(&[
            "/sys/class/leds/RLED/brightness",
            "/sys/class/leds/tlc5947_warm/brightness",
        ]);

        let mut sys = Self {
            status: SystemStatus::default(),
            white_led,
            amber_led,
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

        if let Some(oper) = read_string_sysfs(&["/sys/class/net/wlan0/operstate"]) {
            self.status.wifi_enabled = oper.eq_ignore_ascii_case("up");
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
        copy
    }

    fn set_frontlight(&mut self, brightness: u8, warmth: u8) -> Result<()> {
        let b = brightness.min(100);
        let w = warmth.min(100);
        self.status.frontlight_brightness = b;
        self.status.frontlight_warmth = w;

        if let Some(ref path) = self.white_led {
            let _ = fs::write(path, format!("{b}\n"));
        }
        if let Some(ref path) = self.amber_led {
            let _ = fs::write(path, format!("{w}\n"));
        }
        Ok(())
    }

    fn set_wifi(&mut self, enabled: bool) -> Result<()> {
        self.status.wifi_enabled = enabled;
        let state = if enabled { "up" } else { "down" };
        let _ = Command::new("/sbin/ifconfig").args(["wlan0", state]).status();
        Ok(())
    }

    fn request_sleep(&mut self) -> Result<()> {
        let _ = fs::write("/sys/power/state", "mem");
        Ok(())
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
