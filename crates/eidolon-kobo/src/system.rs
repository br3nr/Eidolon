//! Kobo Sage sysfs controls for ComfortLight PRO frontlight, battery, Wi-Fi,
//! and deep suspend (`mem`) with clean frontlight save/restore.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use eidolon_hal::{SystemControl, SystemStatus};

pub struct KoboSystem {
    status: SystemStatus,
    white_led: Option<PathBuf>,
    warmth_mixer: Option<PathBuf>,
    warmth_is_0_to_10: bool,
    /// Exact brightness active right before `set_frontlight(0, _)` (0 if user was
    /// reading in sunlight with frontlight off), so deep wake restores accurately
    /// before `state-extended=0` with zero spurious flash.
    pre_sleep_brightness: u8,
    /// Cache battery/charging PMIC I2C reads until these deadlines to avoid waking
    /// the PMIC bus on idle polls or blocking wake-up frames.
    cached_battery: Cell<u8>,
    cached_charging: Cell<bool>,
    battery_refresh_after: Cell<Instant>,
    cached_usb: Cell<bool>,
    usb_refresh_after: Cell<Instant>,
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

        let now = Instant::now();
        let mut sys = Self {
            status: SystemStatus::default(),
            white_led,
            warmth_mixer,
            warmth_is_0_to_10,
            pre_sleep_brightness: 0,
            cached_battery: Cell::new(100),
            cached_charging: Cell::new(false),
            battery_refresh_after: Cell::new(now),
            cached_usb: Cell::new(false),
            usb_refresh_after: Cell::new(now),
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

        let now = Instant::now();
        self.cached_battery.set(self.status.battery_percent);
        self.cached_charging.set(self.status.charging);
        self.battery_refresh_after
            .set(now + Duration::from_secs(30));
        self.cached_usb.set(self.status.usb_connected);
        self.usb_refresh_after.set(now + Duration::from_secs(2));

        if let Some(b) = self
            .white_led
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.status.frontlight_brightness = b.min(100);
            self.pre_sleep_brightness = self.status.frontlight_brightness;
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
        let now = Instant::now();
        if now >= self.battery_refresh_after.get() {
            if let Some(cap) = read_u8_sysfs(&[
                "/sys/class/power_supply/battery/capacity",
                "/sys/class/power_supply/mc13892_bat/capacity",
            ]) {
                self.cached_battery.set(cap.min(100));
            }
            if let Some(st) = read_string_sysfs(&["/sys/class/power_supply/battery/status"]) {
                self.cached_charging.set(st.eq_ignore_ascii_case("charging"));
            }
            self.battery_refresh_after
                .set(now + Duration::from_secs(30));
        }

        if now >= self.usb_refresh_after.get() {
            self.cached_usb.set(read_usb_connected());
            self.usb_refresh_after.set(now + Duration::from_secs(2));
        }

        let mut copy = self.status;
        copy.battery_percent = self.cached_battery.get();
        copy.charging = self.cached_charging.get();
        copy.usb_connected = self.cached_usb.get();
        copy
    }

    fn set_frontlight(&mut self, brightness: u8, warmth: u8) -> Result<()> {
        let b = brightness.min(100);
        let w = warmth.min(100);
        // Record the exact pre-sleep brightness whenever the frontlight is turned off
        // (stays 0 if the user was already reading at 0% brightness).
        if b == 0 {
            self.pre_sleep_brightness = self.status.frontlight_brightness;
        } else {
            self.pre_sleep_brightness = b;
        }
        if self.status.frontlight_brightness == b && self.status.frontlight_warmth == w {
            return Ok(());
        }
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
        // 1. Only run Wi-Fi/BT teardown when a wireless interface or combo module is
        //    actually loaded (avoids ~250ms shell/usleep latency on every sleep when
        //    radios are already powered off).
        let radios_loaded = Path::new("/sys/class/net/wlan0").exists()
            || fs::read_to_string("/proc/modules")
                .map(|m| {
                    m.lines().any(|line| {
                        let name = line.split_whitespace().next().unwrap_or("");
                        matches!(
                            name,
                            "moal" | "mlan" | "btnxpuart" | "btusb" | "bcmdhd" | "dhd" | "8189fs" | "8189es"
                        )
                    })
                })
                .unwrap_or(false);
        if self.status.wifi_enabled || radios_loaded {
            let _ = self.set_wifi(false);
        }

        // 2. Tell Kobo's NTX/Sunxi kernel to prepare subsystems (touch/EPDC) for deep suspend.
        let has_extended = Path::new("/sys/power/state-extended").exists();
        if has_extended {
            if let Err(err) = fs::write("/sys/power/state-extended", "1\n") {
                eprintln!("[eidolon] suspend: state-extended=1 failed: {err}");
                return Ok(false);
            }
        }

        // 3. Sync storage (the 1.2s non-blocking grace window in EidolonApp already
        //    let the sleep-screen FullClear EPDC flush & Power-key release settle).
        let _ = Command::new("sync").status();
        std::thread::sleep(Duration::from_millis(60));

        // 4. Enter suspend-to-RAM (retry up to 3 times with short 400ms backoff if
        //    EPDC/IRQ is still settling, so immediate follow-up wakes never stall 3s).
        //    Use SystemTime (RTC-backed) because CLOCK_MONOTONIC pauses during `mem` sleep.
        let mut final_res: std::io::Result<Duration> = Err(std::io::Error::other("not attempted"));
        for attempt in 1..=3 {
            let t_wall = SystemTime::now();
            match fs::write("/sys/power/state", "mem\n") {
                Ok(()) => {
                    final_res = Ok(t_wall.elapsed().unwrap_or(Duration::ZERO));
                    break;
                }
                Err(err) => {
                    eprintln!(
                        "[eidolon] suspend attempt {attempt}/3 (mem) rejected by kernel: {err}"
                    );
                    if attempt < 3 {
                        std::thread::sleep(Duration::from_millis(1000));
                    } else {
                        // Fallback: try `standby` if `mem` is blocked (e.g. USB charging)
                        let t_sb = SystemTime::now();
                        match fs::write("/sys/power/state", "standby\n") {
                            Ok(()) => {
                                final_res = Ok(t_sb.elapsed().unwrap_or(Duration::ZERO));
                            }
                            Err(sb_err) => {
                                eprintln!(
                                    "[eidolon] standby fallback also rejected: {sb_err}"
                                );
                                log_suspend_diagnostics();
                                final_res = Err(err);
                            }
                        }
                    }
                }
            }
        }

        // 5. On a real wake (>= 1s asleep), snap the frontlight back ON *immediately*
        //    before clearing `state-extended=0` (which blocks ~250-350ms waking the Elan
        //    touch controller), so the screen illuminates the instant the CPU resumes!
        let woke_real = matches!(&final_res, Ok(elapsed) if *elapsed >= Duration::from_secs(1));
        if woke_real && self.pre_sleep_brightness > 0 {
            self.status.frontlight_brightness = self.pre_sleep_brightness;
            self.write_frontlight_raw(self.pre_sleep_brightness, self.status.frontlight_warmth);
        }

        // 6. Always clear state-extended on resume or error.
        let t_ext = Instant::now();
        if has_extended {
            let _ = fs::write("/sys/power/state-extended", "0\n");
        }
        let ext_ms = t_ext.elapsed().as_millis();

        match final_res {
            Ok(elapsed) => {
                eprintln!(
                    "[eidolon] suspend resumed cleanly after {:.1}s (state-extended=0 took {}ms)",
                    elapsed.as_secs_f64(),
                    ext_ms
                );
                // Defer PMIC/USB sysfs refresh briefly so wake_from_sleep() renders
                // immediately without stalling on synchronous BD71828 I2C reads.
                let now = Instant::now();
                self.battery_refresh_after.set(now + Duration::from_secs(2));
                self.usb_refresh_after.set(now + Duration::from_secs(1));
                // Only treat as a real user wake if we actually stayed suspended >= 1s;
                // otherwise stay safely on the Sleep lock screen until Power is pressed.
                Ok(woke_real)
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

/// Dump compact kernel power diagnostics to `eidolon.log` when suspend fails, so we can
/// pinpoint any remaining driver/module holding a suspend lock on Kobo Sage.
fn log_suspend_diagnostics() {
    let uid = unsafe { libc::geteuid() };
    let states = fs::read_to_string("/sys/power/state")
        .unwrap_or_default()
        .trim()
        .to_string();
    let usb = read_string_sysfs(&["/sys/class/power_supply/usb/online"]).unwrap_or_default();
    let mods: Vec<String> = fs::read_to_string("/proc/modules")
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .map(String::from)
        .collect();
    eprintln!(
        "[eidolon] suspend diag: euid={uid}, states=[{states}], usb_online={usb}, modules=[{}]",
        mods.join(",")
    );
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
