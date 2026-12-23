//! SQLite library indexer, EPUB/CBZ metadata & cover extractor, and raw
//! pre-dithered 8-bit grayscale thumbnail cache for Eidolon.

pub mod db;
pub mod scanner;
pub mod thumb;

pub use db::{
    BookFormat, BookRecord, BookmarkRecord, LibraryDb, LibraryFilter, ReadingStats, ShelfKind,
    SortOrder,
};
pub use scanner::{scan_directory, ScanStats};
pub use thumb::{load_thumbnail, RawThumbnail, THUMB_HEIGHT, THUMB_WIDTH};
