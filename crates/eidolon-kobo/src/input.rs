//! Linux `evdev` input reader tailored for Kobo Sage (Linux 4.9.56, 32-bit ARM).
//!
//! Key hardware facts verified on Kobo Sage (`N778` / `cadmus`):
//! - Linux 4.9 emits 16-byte `input_event` structs (`u32 tv_sec, u32 tv_usec, ...`).
//! - `/dev/input/event1` is `kx122-accel` (accelerometer) and must be skipped.
//! - `/dev/input/event2` is `Elan Touchscreen` (`0..1919 x 0..1439`) using
//!   MultiC (`ABS_MT_PRESSURE` == 0 indicates release) with `swap_xy + mirror_x`.
//! - `/dev/input/event0` (`gpio-keys`) delivers physical page buttons and magnetic cover Hall switch.

use std::collections::VecDeque;
use std::ffi::CStr;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::time::Duration;

use anyhow::Result;
use eidolon_hal::{Button, InputEvent, InputSource, StylusEvent, TouchPhase};

use crate::coords::{AxisRange, TouchTransform};

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_ABS: u16 = 0x03;
const EV_SW: u16 = 0x05;

const SYN_REPORT: u16 = 0x00;

const KEY_ESC: u16 = 1;
const KEY_HOME: u16 = 102;
const KEY_PAGEUP: u16 = 104;
const KEY_PAGEDOWN: u16 = 109;
const KEY_POWER: u16 = 116;
const KEY_F23: u16 = 193;
const KEY_F24: u16 = 194;
/// Magnetic sleep cover Hall sensor (`SW_LID` = 0x00, or Kobo `KEY_SLEEP` = 142).
const SW_LID: u16 = 0x00;
const KEY_SLEEP: u16 = 142;

const BTN_TOOL_PEN: u16 = 0x140;
const BTN_TOOL_RUBBER: u16 = 0x141;
const BTN_TOUCH: u16 = 0x14a;
const BTN_STYLUS: u16 = 0x14b;
const BTN_STYLUS2: u16 = 0x14c;

const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_PRESSURE: u16 = 0x18;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;
const ABS_MT_PRESSURE: u16 = 0x3a;

/// Exact 16-byte `struct input_event` emitted by Linux 4.9 on 32-bit ARM.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct KernelInputEvent {
    tv_sec: u32,
    tv_usec: u32,
    kind: u16,
    code: u16,
    value: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct InputAbsInfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

struct EvdevDevice {
    file: File,
    name: String,
    is_stylus: bool,
    transform: TouchTransform,
    p_range: AxisRange,
    active_slot: i32,
    raw_x: i32,
    raw_y: i32,
    cur_pressure: u16,
    touch_active: bool,
    prev_touch_active: bool,
    pen_in_range: bool,
    eraser_active: bool,
    side_button: bool,
    dirty_pos: bool,
}

pub struct KoboInput {
    devices: Vec<EvdevDevice>,
    pending: VecDeque<InputEvent>,
    summary: Vec<String>,
}

impl KoboInput {
    pub fn discover(screen_w: u32, screen_h: u32) -> Result<Self> {
        let mut devices = Vec::new();
        let mut summary = Vec::new();

        for idx in 0..16 {
            let path = format!("/dev/input/event{idx}");
            let Ok(file) = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&path)
            else {
                continue;
            };
            let fd = file.as_raw_fd();
            let name = read_device_name(fd).unwrap_or_else(|| format!("event{idx}"));
            let lower = name.to_ascii_lowercase();

            // Skip accelerometers/gyros (e.g. kx122-accel on Kobo Sage) so their
            // continuous ABS_X/Y gravity readings never interfere with touch input.
            if lower.contains("accel") || lower.contains("gyro") || lower.contains("kx122") {
                summary.push(format!("{path}: {name} [skipped sensor]"));
                continue;
            }

            let mt_x = read_abs_range(fd, ABS_MT_POSITION_X);
            let mt_y = read_abs_range(fd, ABS_MT_POSITION_Y);
            let abs_x = read_abs_range(fd, ABS_X);
            let abs_y = read_abs_range(fd, ABS_Y);
            let p_range = read_abs_range(fd, ABS_MT_PRESSURE)
                .or_else(|| read_abs_range(fd, ABS_PRESSURE))
                .unwrap_or(AxisRange::new(0, 4095));

            let x_range = mt_x
                .or(abs_x)
                .unwrap_or(AxisRange::new(0, screen_w as i32 - 1));
            let y_range = mt_y
                .or(abs_y)
                .unwrap_or(AxisRange::new(0, screen_h as i32 - 1));

            let transform = TouchTransform::for_kobo_portrait(x_range, y_range, screen_w, screen_h);
            let is_stylus = lower.contains("pen")
                || lower.contains("stylus")
                || lower.contains("wacom")
                || lower.contains("digitizer");

            summary.push(format!(
                "{path}: {name} ({}..{} x {}..{}, swap={}, mirX={})",
                x_range.min,
                x_range.max,
                y_range.min,
                y_range.max,
                transform.swap_xy,
                transform.mirror_x
            ));

            devices.push(EvdevDevice {
                file,
                name,
                is_stylus,
                transform,
                p_range,
                active_slot: 0,
                raw_x: 0,
                raw_y: 0,
                cur_pressure: 0,
                touch_active: false,
                prev_touch_active: false,
                pen_in_range: false,
                eraser_active: false,
                side_button: false,
                dirty_pos: false,
            });
        }

        Ok(Self {
            devices,
            pending: VecDeque::new(),
            summary,
        })
    }

    fn process_raw(&mut self, dev_idx: usize, ev: KernelInputEvent) {
        let dev = &mut self.devices[dev_idx];

        match ev.kind {
            EV_SW if ev.code == SW_LID => {
                // Magnetic sleep cover: 1 = closed (sleep), 0 = opened (wake)
                if ev.value == 1 {
                    self.pending.push_back(InputEvent::ButtonDown(Button::Power));
                } else if ev.value == 0 {
                    self.pending.push_back(InputEvent::ButtonDown(Button::Wake));
                }
            }
            EV_KEY => match ev.code {
                KEY_F23 | KEY_PAGEDOWN => {
                    let out = if ev.value != 0 {
                        InputEvent::ButtonDown(Button::PageNext)
                    } else {
                        InputEvent::ButtonUp(Button::PageNext)
                    };
                    self.pending.push_back(out);
                }
                KEY_F24 | KEY_PAGEUP => {
                    let out = if ev.value != 0 {
                        InputEvent::ButtonDown(Button::PagePrev)
                    } else {
                        InputEvent::ButtonUp(Button::PagePrev)
                    };
                    self.pending.push_back(out);
                }
                KEY_POWER | KEY_SLEEP => {
                    if ev.value == 1 {
                        self.pending.push_back(InputEvent::ButtonDown(Button::Power));
                    }
                }
                KEY_HOME => {
                    if ev.value == 1 {
                        self.pending.push_back(InputEvent::ButtonDown(Button::Home));
                    }
                }
                KEY_ESC => {
                    if ev.value == 1 {
                        self.pending.push_back(InputEvent::ButtonDown(Button::Back));
                    }
                }
                BTN_TOOL_PEN => {
                    dev.is_stylus = true;
                    dev.pen_in_range = ev.value != 0;
                    if !dev.pen_in_range {
                        dev.eraser_active = false;
                        dev.touch_active = false;
                    }
                }
                BTN_TOOL_RUBBER => {
                    dev.is_stylus = true;
                    dev.eraser_active = ev.value != 0;
                    dev.pen_in_range = ev.value != 0;
                    if !dev.pen_in_range {
                        dev.touch_active = false;
                    }
                }
                BTN_STYLUS | BTN_STYLUS2 => {
                    dev.side_button = ev.value != 0;
                }
                BTN_TOUCH => {
                    dev.touch_active = ev.value != 0;
                }
                _ => {}
            },
            EV_ABS => match ev.code {
                ABS_MT_SLOT => {
                    dev.active_slot = ev.value;
                }
                ABS_MT_POSITION_X if dev.active_slot == 0 => {
                    dev.raw_x = ev.value;
                    dev.dirty_pos = true;
                }
                ABS_MT_POSITION_Y if dev.active_slot == 0 => {
                    dev.raw_y = ev.value;
                    dev.dirty_pos = true;
                }
                ABS_X => {
                    dev.raw_x = ev.value;
                    dev.dirty_pos = true;
                }
                ABS_Y => {
                    dev.raw_y = ev.value;
                    dev.dirty_pos = true;
                }
                ABS_MT_TRACKING_ID if dev.active_slot == 0 => {
                    dev.touch_active = ev.value >= 0;
                }
                ABS_MT_PRESSURE if dev.active_slot == 0 => {
                    // Kobo Sage Elan MultiC protocol: pressure > 0 = contact, 0 = release
                    let mapped = dev.p_range.map_to(ev.value, 4096).clamp(0, 4095) as u16;
                    dev.cur_pressure = mapped;
                    dev.touch_active = ev.value > 0;
                }
                ABS_PRESSURE => {
                    let mapped = dev.p_range.map_to(ev.value, 4096).clamp(0, 4095) as u16;
                    dev.cur_pressure = mapped;
                    if dev.is_stylus || dev.pen_in_range {
                        dev.touch_active = ev.value > 0;
                    }
                }
                _ => {}
            },
            EV_SYN if ev.code == SYN_REPORT => {
                let phase = match (dev.prev_touch_active, dev.touch_active) {
                    (false, true) => Some(TouchPhase::Down),
                    (true, true) if dev.dirty_pos => Some(TouchPhase::Move),
                    (true, false) => Some(TouchPhase::Up),
                    _ => None,
                };
                dev.prev_touch_active = dev.touch_active;
                dev.dirty_pos = false;

                if let Some(phase) = phase {
                    let (sx, sy) = dev.transform.transform(dev.raw_x, dev.raw_y);
                    let event = if dev.is_stylus || dev.pen_in_range {
                        InputEvent::Stylus(StylusEvent {
                            x: sx,
                            y: sy,
                            pressure: dev.cur_pressure.max(1024),
                            side_button: dev.side_button,
                            eraser: dev.eraser_active,
                            phase,
                        })
                    } else {
                        InputEvent::Touch {
                            x: sx,
                            y: sy,
                            phase,
                        }
                    };
                    self.pending.push_back(event);
                }
            }
            _ => {}
        }
    }
}

impl InputSource for KoboInput {
    fn poll_event(&mut self, timeout: Duration) -> Result<Option<InputEvent>> {
        if let Some(ev) = self.pending.pop_front() {
            return Ok(Some(ev));
        }
        if self.devices.is_empty() {
            std::thread::sleep(timeout.min(Duration::from_millis(50)));
            return Ok(None);
        }

        let mut pollfds: Vec<libc::pollfd> = self
            .devices
            .iter()
            .map(|d| libc::pollfd {
                fd: d.file.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();

        let timeout_ms = timeout.as_millis().min(i32::MAX as u128) as libc::c_int;
        let ready =
            unsafe { libc::poll(pollfds.as_mut_ptr(), pollfds.len() as libc::nfds_t, timeout_ms) };
        if ready <= 0 {
            return Ok(None);
        }

        let mut raw_buf = [0u8; std::mem::size_of::<KernelInputEvent>() * 16];
        for (idx, pfd) in pollfds.iter().enumerate() {
            if (pfd.revents & libc::POLLIN) == 0 {
                continue;
            }
            let Ok(n) = self.devices[idx].file.read(&mut raw_buf) else {
                continue;
            };
            let stride = std::mem::size_of::<KernelInputEvent>();
            let count = n / stride;
            for i in 0..count {
                let mut ev = KernelInputEvent::default();
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        raw_buf.as_ptr().add(i * stride),
                        (&mut ev as *mut KernelInputEvent).cast::<u8>(),
                        stride,
                    );
                }
                self.process_raw(idx, ev);
            }
        }

        Ok(self.pending.pop_front())
    }

    fn probe_summary(&self) -> Vec<String> {
        let _ = self.devices.iter().map(|d| &d.name);
        self.summary.clone()
    }
}

fn read_device_name(fd: libc::c_int) -> Option<String> {
    const EVIOCGNAME_128: libc::c_ulong =
        (2 << 30) | (128 << 16) | ((b'E' as libc::c_ulong) << 8) | 0x06;
    let mut buf = [0u8; 128];
    let rv = unsafe { libc::ioctl(fd, EVIOCGNAME_128 as _, buf.as_mut_ptr()) };
    if rv <= 0 {
        return None;
    }
    buf[127] = 0;
    let s = unsafe { CStr::from_ptr(buf.as_ptr().cast()) }
        .to_string_lossy()
        .trim()
        .to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn read_abs_range(fd: libc::c_int, axis: u16) -> Option<AxisRange> {
    let req: libc::c_ulong = (2 << 30)
        | ((std::mem::size_of::<InputAbsInfo>() as libc::c_ulong) << 16)
        | ((b'E' as libc::c_ulong) << 8)
        | (0x40 + u64::from(axis)) as libc::c_ulong;
    let mut info = InputAbsInfo::default();
    let rv = unsafe { libc::ioctl(fd, req as _, &mut info) };
    if rv < 0 || info.maximum <= info.minimum {
        return None;
    }
    Some(AxisRange::new(info.minimum, info.maximum))
}
