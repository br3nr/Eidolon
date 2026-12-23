//! Touch & stylus coordinate calibration for Kobo Sage (N778 / Cadmus).
//!
//! On Kobo Sage in Portrait upright (`FORCE_ROTA_UR`, `1440×1920`), the Elan
//! capacitive/MPP digitizer reports raw axes in landscape orientation:
//! - `ABS_MT_POSITION_X`: `0..=1919` (maps to portrait Y, top-to-bottom)
//! - `ABS_MT_POSITION_Y`: `0..=1439` (maps to portrait X, mirrored right-to-left)
//!
//! This matches both KOReader (`KoboCadmus`: `touch_switch_xy = true`,
//! `touch_mirrored_x = true`, `touch_mirrored_y = false`) and Plato
//! (`Model::Sage` at `startup_rotation = 1`).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AxisRange {
    pub min: i32,
    pub max: i32,
}

impl AxisRange {
    pub const fn new(min: i32, max: i32) -> Self {
        Self { min, max }
    }

    pub fn map_to(&self, raw: i32, target_size: u32) -> i32 {
        if target_size == 0 {
            return 0;
        }
        let max_out = (target_size - 1) as i32;
        if self.max <= self.min {
            return raw.clamp(0, max_out);
        }
        let span = (self.max - self.min) as i64;
        let pos = (raw - self.min).clamp(0, self.max - self.min) as i64;
        ((pos * i64::from(max_out)) / span) as i32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TouchTransform {
    pub swap_xy: bool,
    pub mirror_x: bool,
    pub mirror_y: bool,
    pub x_range: AxisRange,
    pub y_range: AxisRange,
    pub screen_w: u32,
    pub screen_h: u32,
}

impl TouchTransform {
    /// Detect the appropriate Portrait UR transform from reported `EVIOCGABS` ranges.
    /// When a landscape digitizer (`x_span > y_span`) sits on a portrait display
    /// (`screen_h > screen_w`) — as on Kobo Sage (`1920×1440` Elan over `1440×1920`) —
    /// enable `swap_xy = true` and `mirror_x = true`.
    pub fn for_kobo_portrait(
        x_range: AxisRange,
        y_range: AxisRange,
        screen_w: u32,
        screen_h: u32,
    ) -> Self {
        let x_span = (x_range.max - x_range.min).max(1);
        let y_span = (y_range.max - y_range.min).max(1);
        let swap_xy = screen_h > screen_w && x_span > y_span;
        Self {
            swap_xy,
            mirror_x: swap_xy,
            mirror_y: false,
            x_range,
            y_range,
            screen_w,
            screen_h,
        }
    }

    /// Transform raw `(raw_x, raw_y)` into portrait screen `(screen_x, screen_y)`.
    pub fn transform(&self, raw_x: i32, raw_y: i32) -> (i32, i32) {
        let (mut sx, mut sy) = if self.swap_xy {
            (
                self.y_range.map_to(raw_y, self.screen_w),
                self.x_range.map_to(raw_x, self.screen_h),
            )
        } else {
            (
                self.x_range.map_to(raw_x, self.screen_w),
                self.y_range.map_to(raw_y, self.screen_h),
            )
        };

        if self.mirror_x && self.screen_w > 0 {
            sx = (self.screen_w as i32 - 1) - sx;
        }
        if self.mirror_y && self.screen_h > 0 {
            sy = (self.screen_h as i32 - 1) - sy;
        }
        (
            sx.clamp(0, self.screen_w as i32 - 1),
            sy.clamp(0, self.screen_h as i32 - 1),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kobo_sage_elan_touchscreen_maps_all_four_corners_accurately() {
        // Observed from real Kobo Sage N778 eidolon.log:
        // /dev/input/event2: Elan Touchscreen (x:0..1919, y:0..1439)
        let tf = TouchTransform::for_kobo_portrait(
            AxisRange::new(0, 1919),
            AxisRange::new(0, 1439),
            1440,
            1920,
        );
        assert!(tf.swap_xy);
        assert!(tf.mirror_x);
        assert!(!tf.mirror_y);

        // Top-left of portrait screen: raw_x=0 (top), raw_y=1439 (left after mirror_x)
        assert_eq!(tf.transform(0, 1439), (0, 0));
        // Top-right of portrait screen: raw_x=0 (top), raw_y=0 (right after mirror_x)
        assert_eq!(tf.transform(0, 0), (1439, 0));
        // Bottom-left of portrait screen: raw_x=1919 (bottom), raw_y=1439 (left)
        assert_eq!(tf.transform(1919, 1439), (0, 1919));
        // Bottom-right of portrait screen: raw_x=1919 (bottom), raw_y=0 (right)
        assert_eq!(tf.transform(1919, 0), (1439, 1919));
        // Center of screen
        assert_eq!(tf.transform(960, 720), (719, 960));
    }
}
