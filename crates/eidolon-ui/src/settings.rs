//! Persistent user settings saved to `/mnt/onboard/.adds/eidolon/settings.json`.

use std::fs;
use std::path::Path;

use anyhow::Result;
use eidolon_reader::{DitherMode, MangaOptions, ReaderPrefs};
use serde::{Deserialize, Serialize};

/// Visual layout for the locked Sleep Screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SleepStyle {
    /// Editorial gallery mat with high-res dithered book cover, title, author & progress.
    #[default]
    FramedCover,
    /// Edge-to-edge full-screen high-res dithered book cover with a quiet paper colophon pill.
    FullCover,
    /// Minimal typography-only almanac card (no cover image).
    Minimal,
}

impl SleepStyle {
    pub const fn next(self) -> Self {
        match self {
            Self::FramedCover => Self::FullCover,
            Self::FullCover => Self::Minimal,
            Self::Minimal => Self::FramedCover,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::FramedCover => "Cover",
            Self::FullCover => "Full Cover",
            Self::Minimal => "Minimal",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserSettings {
    pub font_size: f32,
    pub margin_x: i32,
    pub manga_auto_crop: bool,
    pub manga_split_spreads: bool,
    pub manga_rtl: bool,
    pub manga_gamma: f32,
    pub manga_atkinson: bool,
    /// Full anti-ghosting flash cadence in manga mode (1, 2, 3, or 6 pages; default 3).
    #[serde(default = "default_manga_flash_every")]
    pub manga_flash_every: u8,
    /// Selected EPUB reader typeface ("Newsreader", "Atkinson", or a user font in `/mnt/onboard/fonts/`).
    #[serde(default = "default_reader_font")]
    pub reader_font: String,
    /// Swap Kobo Sage physical page-turn buttons (top <-> bottom) for left/right grip preference.
    #[serde(default)]
    pub swap_page_buttons: bool,
    /// Invert reader pages (white ink on deep black paper) for low-light night reading.
    #[serde(default)]
    pub night_mode: bool,
    /// Idle minutes before rendering the book-cover sleep screen & suspending (0 = Off).
    pub auto_sleep_mins: u16,
    /// Visual presentation of the lock/sleep screen (`FramedCover`, `FullCover`, `Minimal`).
    #[serde(default)]
    pub sleep_style: SleepStyle,
    pub list_view: bool,
}

fn default_manga_flash_every() -> u8 {
    3
}

fn default_reader_font() -> String {
    "Newsreader".to_string()
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            font_size: 38.0,
            margin_x: 112,
            manga_auto_crop: true,
            manga_split_spreads: true,
            manga_rtl: true,
            manga_gamma: 1.6,
            manga_atkinson: false,
            manga_flash_every: 3,
            reader_font: default_reader_font(),
            swap_page_buttons: false,
            night_mode: false,
            auto_sleep_mins: 10,
            sleep_style: SleepStyle::FramedCover,
            list_view: false,
        }
    }
}

impl UserSettings {
    pub fn load_or_default(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, json)?;
        Ok(())
    }

    pub fn reader_prefs(&self) -> ReaderPrefs {
        ReaderPrefs {
            font_size: self.font_size.clamp(24.0, 56.0),
            margin_x: self.margin_x.clamp(64, 152),
            ..ReaderPrefs::default()
        }
    }

    pub fn manga_options(&self) -> MangaOptions {
        MangaOptions {
            auto_crop: self.manga_auto_crop,
            split_spreads: self.manga_split_spreads,
            rtl: self.manga_rtl,
            gamma: self.manga_gamma.clamp(0.8, 2.4),
            dither: if self.manga_atkinson {
                DitherMode::Atkinson1Bit
            } else {
                DitherMode::FloydSteinberg4Bit
            },
        }
    }

    pub fn cycle_auto_sleep(&mut self) {
        self.auto_sleep_mins = match self.auto_sleep_mins {
            5 => 10,
            10 => 15,
            15 => 30,
            30 => 0,
            _ => 5,
        };
    }

    pub fn cycle_manga_flash(&mut self) {
        self.manga_flash_every = match self.manga_flash_every {
            1 => 2,
            2 => 3,
            3 => 6,
            _ => 1,
        };
    }

    pub fn cycle_sleep_style(&mut self) {
        self.sleep_style = self.sleep_style.next();
    }

    pub fn auto_sleep_label(&self) -> String {
        if self.auto_sleep_mins == 0 {
            "Off".to_string()
        } else {
            format!("{} min", self.auto_sleep_mins)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip_json() {
        let tmp = std::env::temp_dir().join(format!("eidolon_settings_{}.json", std::process::id()));
        let s = UserSettings {
            font_size: 42.0,
            auto_sleep_mins: 15,
            manga_atkinson: true,
            ..UserSettings::default()
        };
        s.save(&tmp).unwrap();

        let loaded = UserSettings::load_or_default(&tmp);
        assert_eq!(loaded, s);
        let _ = fs::remove_file(&tmp);
    }
}
