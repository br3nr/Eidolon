//! Core Eidolon UI built on a calm Paper & Ink editorial stationery system:
//! Library Bookshelf & Index, Fine-Press EPUB/Manga Reader, Graph-Paper Stylus
//! Notes Studio, Catalogs Ledger, Book-Cover Sleep Screen, and Hardware Tools.

pub mod components;
pub mod render;
pub mod settings;
pub mod state;

pub use settings::{SleepStyle, UserSettings};
pub use state::{
    Action, AppSignal, EidolonApp, LibraryEntry, LibraryViewMode, Overlay, Screen, SeriesStack,
};
