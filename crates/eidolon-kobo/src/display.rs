use std::ffi::CStr;
use std::time::Instant;

use anyhow::{bail, Result};
use eidolon_hal::{DeviceInfo, Display, Rect, RefreshMode, RefreshReport};

#[repr(C)]
struct EidolonFbInfo {
    view_width: u32,
    view_height: u32,
    screen_dpi: u32,
    is_sunxi: u8,
    is_kobo: u8,
    bpp: u8,
    _pad: u8,
    device_name: [libc::c_char; 32],
}

extern "C" {
    fn eidolon_fbink_open(out_info: *mut EidolonFbInfo) -> libc::c_int;
    fn eidolon_fbink_close(fbfd: libc::c_int) -> libc::c_int;
    fn eidolon_fbink_blit_gray8(
        fbfd: libc::c_int,
        pixels: *const u8,
        width: libc::c_int,
        height: libc::c_int,
        len: libc::size_t,
        x_off: i16,
        y_off: i16,
        mode_code: u8,
    ) -> libc::c_int;
    fn eidolon_fbink_full_refresh(
        fbfd: libc::c_int,
        width: u32,
        height: u32,
    ) -> libc::c_int;
}

fn mode_to_code(mode: RefreshMode) -> u8 {
    match mode {
        RefreshMode::FastA2 => 0,
        RefreshMode::FastDu => 1,
        RefreshMode::PartialGray => 2,
        RefreshMode::FullClear => 3,
    }
}

pub struct KoboDisplay {
    fbfd: libc::c_int,
    info: DeviceInfo,
}

impl KoboDisplay {
    pub fn open() -> Result<Self> {
        let mut raw = EidolonFbInfo {
            view_width: 0,
            view_height: 0,
            screen_dpi: 300,
            is_sunxi: 0,
            is_kobo: 1,
            bpp: 8,
            _pad: 0,
            device_name: [0; 32],
        };

        let fbfd = unsafe { eidolon_fbink_open(&mut raw) };
        if fbfd < 0 {
            bail!("eidolon_fbink_open failed with code {fbfd}");
        }

        let model = unsafe {
            CStr::from_ptr(raw.device_name.as_ptr())
                .to_string_lossy()
                .trim()
                .to_string()
        };
        let model = if model.is_empty() {
            "Kobo Sage (N778)".to_string()
        } else {
            format!("Kobo {model}")
        };

        let info = DeviceInfo {
            model,
            width: raw.view_width.max(1440),
            height: raw.view_height.max(1920),
            dpi: raw.screen_dpi.max(300),
            is_sunxi: raw.is_sunxi != 0,
            backend: format!("FBInk ({}-bit, sunxi={})", raw.bpp, raw.is_sunxi != 0),
        };

        Ok(Self { fbfd, info })
    }
}

impl Drop for KoboDisplay {
    fn drop(&mut self) {
        if self.fbfd >= 0 {
            unsafe {
                eidolon_fbink_close(self.fbfd);
            }
        }
    }
}

impl Display for KoboDisplay {
    fn width(&self) -> u32 {
        self.info.width
    }

    fn height(&self) -> u32 {
        self.info.height
    }

    fn device_info(&self) -> DeviceInfo {
        self.info.clone()
    }

    fn blit_gray8(
        &mut self,
        region: Rect,
        pixels: &[u8],
        mode: RefreshMode,
    ) -> Result<RefreshReport> {
        let t0 = Instant::now();
        let expected = (region.w as usize) * (region.h as usize);
        if pixels.len() < expected {
            bail!(
                "blit_gray8 buffer too small: got {}, expected {} for {}x{}",
                pixels.len(),
                expected,
                region.w,
                region.h
            );
        }

        let rv = unsafe {
            eidolon_fbink_blit_gray8(
                self.fbfd,
                pixels.as_ptr(),
                region.w as libc::c_int,
                region.h as libc::c_int,
                expected,
                region.x as i16,
                region.y as i16,
                mode_to_code(mode),
            )
        };
        if rv < 0 {
            bail!("eidolon_fbink_blit_gray8 failed with code {rv}");
        }

        Ok(RefreshReport {
            region,
            mode,
            duration: t0.elapsed(),
        })
    }

    fn full_refresh(&mut self) -> Result<RefreshReport> {
        let t0 = Instant::now();
        let rv = unsafe {
            eidolon_fbink_full_refresh(self.fbfd, self.info.width, self.info.height)
        };
        if rv < 0 {
            bail!("eidolon_fbink_full_refresh failed with code {rv}");
        }
        Ok(RefreshReport {
            region: Rect::new(0, 0, self.info.width, self.info.height),
            mode: RefreshMode::FullClear,
            duration: t0.elapsed(),
        })
    }
}
