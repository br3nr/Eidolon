//! SQLite library indexer, EPUB/CBZ metadata & cover extractor, and raw
//! pre-dithered 8-bit grayscale thumbnail cache for Eidolon.

pub mod db;
pub mod scanner;
pub mod thumb;

pub use db::{
    BookFormat, BookRecord, BookmarkRecord, LibraryDb, LibraryFilter, ReadingStats, ShelfKind,
    SortOrder,
};
pub use scanner::{
    extract_book_cover_bytes, infer_series_from_title_and_path, scan_directory, simple_hash_key,
    ScanStats,
};
pub use thumb::{
    build_and_cache_hd_cover, load_thumbnail, RawThumbnail, THUMB_HEIGHT, THUMB_WIDTH,
};
