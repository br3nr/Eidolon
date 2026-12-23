//! Ultra-fast Reader Engine for Eidolon:
//! - Real EPUB spine/TOC parser & deterministic paginator
//! - Plain text / Markdown reader
//! - Embedded KCC-style CBZ manga pipeline (auto-crop, RTL/LTR spread splitting,
//!   gamma/contrast LUT, native 1440×1920 scaling, Floyd-Steinberg / Atkinson dithering)
//! - Sliding-window `N±1` pre-rendered grayscale bitmap cache with background prefetch

pub mod epub;
pub mod manga;
pub mod paginator;
pub mod session;

pub use manga::{DitherMode, MangaOptions};
pub use paginator::{ReaderPrefs, TocEntry};
pub use session::{BookSession, PageRender, ReaderKind};
